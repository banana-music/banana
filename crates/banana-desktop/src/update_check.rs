//! Asks GitHub whether a newer Banana has been released. It asks one fixed address where the newest release is and takes
//! only a version number from the answer: nothing is downloaded, installed or run, and the address is never opened.

use crate::addons::install::{Releases, latest_tag};
use banana_addon::is_later_version;
use banana_host::UpdateOutcome;
use std::{
    hash::{BuildHasher, RandomState},
    time::Duration,
};

const REPO: &str = "banana-music/banana";
/// The longest a tag may be.
const MAX_TAG_BYTES: usize = 32;

/// `base` and a random part of `range` on top, to spread repeated checks out.
pub(crate) fn spread_out(base: Duration, range: Duration) -> Duration {
    let random = RandomState::new().hash_one(0u8);
    base + Duration::from_millis(random % (range.as_millis() as u64 + 1))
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
    let tag = match latest_tag(releases, REPO) {
        Ok(Some(tag)) => tag,
        // A repository with no full release.
        Ok(None) => return UpdateOutcome::NoRelease,
        Err(_) => return UpdateOutcome::Failed,
    };
    match tag_version(&tag) {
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

    struct Answer(u16, Option<String>);

    impl Releases for Answer {
        fn get(&self, url: &str, _accept: &str) -> io::Result<Reply> {
            assert_eq!(
                url,
                "https://github.com/banana-music/banana/releases/latest"
            );
            Ok(Reply {
                status: self.0,
                location: self.1.clone(),
                body: Box::new(io::empty()),
            })
        }
    }

    struct Offline;

    impl Releases for Offline {
        fn get(&self, _url: &str, _accept: &str) -> io::Result<Reply> {
            Err(io::Error::other("offline"))
        }
    }

    const RELEASES: &str = "https://github.com/banana-music/banana/releases";

    fn sent_to(location: &str) -> UpdateOutcome {
        check(&Answer(302, Some(location.to_owned())), "0.1.0")
    }

    #[test]
    fn only_a_later_release_counts() {
        let tagged = |tag: &str| sent_to(&format!("{RELEASES}/tag/{tag}"));
        assert_eq!(tagged("v0.2.0"), UpdateOutcome::Newer("0.2.0".into()));
        assert_eq!(tagged("v0.10.0"), UpdateOutcome::Newer("0.10.0".into()));
        for same_or_older in ["v0.1.0", "v0.1", "v0.0.9"] {
            assert_eq!(tagged(same_or_older), UpdateOutcome::Current);
        }
        assert_eq!(sent_to(RELEASES), UpdateOutcome::NoRelease);
    }

    #[test]
    fn anything_else_is_quiet() {
        let asked = |status| check(&Answer(status, None), "0.1.0");
        assert_eq!(asked(404), UpdateOutcome::NoRelease);
        for status in [200, 302, 403, 429, 500] {
            assert_eq!(asked(status), UpdateOutcome::Failed);
        }
        for tag in ["0.2.0", "v2", "v0.2.0-beta.1", "v0.2.0/../../evil", ""] {
            let location = format!("{RELEASES}/tag/{tag}");
            assert_eq!(sent_to(&location), UpdateOutcome::Failed, "{tag}");
        }
        assert_eq!(sent_to("https://github.com/login"), UpdateOutcome::Failed);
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
