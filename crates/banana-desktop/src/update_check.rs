//! Asks GitHub whether a newer Banana has been released. It asks one fixed address where the newest release is and takes
//! only a version number from the answer: nothing is downloaded, installed or run, and the address is never opened.
//!
//! Not every release has a file for a Mac. On a Mac it therefore also asks for the address of that file in a newer release, and
//! without the file there is no notice. Banana does not follow the file's redirect.

#[cfg(all(target_os = "macos", not(feature = "cdp-test")))]
use crate::addons::install::GitHub;
use crate::addons::install::{Releases, latest_tag};
#[cfg(target_os = "macos")]
use crate::diag_log::DiagLog;
use banana_addon::{asset_url, is_download_url, is_later_version};
use banana_host::UpdateOutcome;
#[cfg(target_os = "macos")]
use std::sync::Arc;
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

/// Whether `uri` is an address that [`release_page`] builds.
pub fn is_release_page(uri: &str) -> bool {
    uri.rsplit_once("/v")
        .and_then(|(_, version)| release_page(version))
        .is_some_and(|page| page == uri)
}

/// The file for a Mac in the release of `version`. `tools/macos/package.sh` gives it this name.
fn mac_file(version: &str) -> String {
    format!("Banana-{version}-arm64.dmg")
}

/// Where a Mac asks. A test build asks nobody about a new Banana, or a stand-in server on this computer with
/// `BANANA_TEST_UPDATES=http://127.0.0.1:<port>`. This is not about add-ons: with an official one installed, a test build on a
/// Mac still asks GitHub about newer releases of it.
#[cfg(all(target_os = "macos", feature = "cdp-test"))]
pub fn source(_: &DiagLog) -> Option<Arc<dyn Releases>> {
    let base = std::env::var("BANANA_TEST_UPDATES").ok()?;
    Some(Arc::new(crate::theme_gallery::StandIn::new(&base)?))
}

/// Where a Mac asks.
#[cfg(all(target_os = "macos", not(feature = "cdp-test")))]
pub fn source(diag: &DiagLog) -> Option<Arc<dyn Releases>> {
    let github = GitHub::with_timeout(Duration::from_secs(20)).logging_to(diag.clone());
    Some(Arc::new(github))
}

/// Asks once. Every failure, also a rate limit and an answer that does not read, is [`UpdateOutcome::Failed`].
pub fn check(releases: &dyn Releases, current: &str) -> UpdateOutcome {
    check_on(cfg!(target_os = "macos"), releases, current)
}

fn check_on(mac: bool, releases: &dyn Releases, current: &str) -> UpdateOutcome {
    let tag = match latest_tag(releases, REPO) {
        Ok(Some(tag)) => tag,
        // A repository with no full release.
        Ok(None) => return UpdateOutcome::NoRelease,
        Err(_) => return UpdateOutcome::Failed,
    };
    let Some(newest) = tag_version(&tag) else {
        return UpdateOutcome::Failed;
    };
    if !is_later_version(newest, current) {
        return UpdateOutcome::Current;
    }
    if mac {
        match has_mac_file(releases, &tag, newest) {
            Some(true) => {}
            Some(false) => return UpdateOutcome::NotForMac,
            None => return UpdateOutcome::Failed,
        }
    }
    UpdateOutcome::Newer(newest.to_owned())
}

/// Whether the release has the file for a Mac, or `None` without a clear answer. GitHub sends whoever asks for a file on to
/// where it keeps it, and says 404 for one that is not there. The address is built here, and nobody follows the answer.
fn has_mac_file(releases: &dyn Releases, tag: &str, version: &str) -> Option<bool> {
    let url = asset_url(REPO, tag, &mac_file(version))?;
    let reply = releases.get(&url, "application/octet-stream").ok()?;
    match reply.status {
        301 | 302 | 303 | 307 | 308 => {
            let to = reply.location?;
            // A page of GitHub itself, such as its sign-in, is not the file.
            (is_download_url(&to) && !to.starts_with("https://github.com/")).then_some(true)
        }
        404 => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::install::Reply;
    use std::{
        io::{self, Read},
        sync::Mutex,
    };

    const RELEASES: &str = "https://github.com/banana-music/banana/releases";
    /// Where GitHub sends whoever asks for a file that is there.
    const STORE: &str =
        "https://release-assets.githubusercontent.com/github-production-release-asset/1/2?sig=3";

    /// A status and where it sends to, or no answer at all.
    type Answer = Option<(u16, Option<String>)>;

    fn sends_to(location: &str) -> Answer {
        Some((302, Some(location.to_owned())))
    }

    fn says(status: u16) -> Answer {
        Some((status, None))
    }

    /// Stands in for GitHub: one answer about the newest release and one about every file. It notes what it was asked.
    struct FakeGitHub {
        latest: Answer,
        file: Answer,
        asked: Mutex<Vec<String>>,
    }

    impl FakeGitHub {
        fn new(latest: Answer, file: Answer) -> Self {
            Self {
                latest,
                file,
                asked: Mutex::default(),
            }
        }

        fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }
    }

    /// The content of a file. Nobody may take any of it.
    struct Unread;

    impl Read for Unread {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            panic!("the answer was read");
        }
    }

    impl Releases for FakeGitHub {
        fn get(&self, url: &str, _accept: &str) -> io::Result<Reply> {
            self.asked.lock().unwrap().push(url.to_owned());
            let answer = if url == format!("{RELEASES}/latest") {
                &self.latest
            } else {
                assert!(url.starts_with(&format!("{RELEASES}/download/")), "{url}");
                &self.file
            };
            let (status, location) = answer.clone().ok_or(io::ErrorKind::NotConnected)?;
            Ok(Reply {
                status,
                location,
                body: Box::new(Unread),
            })
        }
    }

    fn tagged(tag: &str) -> Answer {
        sends_to(&format!("{RELEASES}/tag/{tag}"))
    }

    /// What a Banana 0.1.0 finds on Windows and on a Mac, with the Mac's file in every release.
    fn on_both(latest: Answer) -> UpdateOutcome {
        let [windows, mac] = [false, true].map(|mac| {
            let github = FakeGitHub::new(latest.clone(), sends_to(STORE));
            check_on(mac, &github, "0.1.0")
        });
        assert_eq!(windows, mac);
        mac
    }

    #[test]
    fn only_a_later_release_counts() {
        let found = |tag| on_both(tagged(tag));
        assert_eq!(found("v0.2.0"), UpdateOutcome::Newer("0.2.0".into()));
        assert_eq!(found("v0.10.0"), UpdateOutcome::Newer("0.10.0".into()));
        for same_or_older in ["v0.1.0", "v0.1", "v0.0.9"] {
            assert_eq!(found(same_or_older), UpdateOutcome::Current);
        }
        assert_eq!(on_both(sends_to(RELEASES)), UpdateOutcome::NoRelease);
    }

    #[test]
    fn anything_else_is_quiet() {
        assert_eq!(on_both(says(404)), UpdateOutcome::NoRelease);
        for status in [200, 302, 403, 429, 500] {
            assert_eq!(on_both(says(status)), UpdateOutcome::Failed);
        }
        for tag in ["0.2.0", "v2", "v0.2.0-beta.1", "v0.2.0/../../evil", ""] {
            assert_eq!(on_both(tagged(tag)), UpdateOutcome::Failed, "{tag}");
        }
        let login = sends_to("https://github.com/login");
        assert_eq!(on_both(login), UpdateOutcome::Failed);
        assert_eq!(on_both(None), UpdateOutcome::Failed);
    }

    #[test]
    fn a_mac_hears_only_of_a_release_that_has_its_file() {
        let check = |file| check_on(true, &FakeGitHub::new(tagged("v0.2.0"), file), "0.1.0");
        assert_eq!(check(sends_to(STORE)), UpdateOutcome::Newer("0.2.0".into()));
        assert_eq!(check(says(404)), UpdateOutcome::NotForMac);
        assert_eq!(check(None), UpdateOutcome::Failed, "offline");
        for status in [200, 204, 302, 401, 403, 429, 500, 503] {
            assert_eq!(check(says(status)), UpdateOutcome::Failed, "{status}");
        }
        for odd in [
            "",
            "https://github.com/login?return_to=file",
            "https://example.com/Banana-0.2.0-arm64.dmg",
            "http://release-assets.githubusercontent.com/file",
            "https://release-assets.githubusercontent.com.example.com/file",
        ] {
            assert_eq!(check(sends_to(odd)), UpdateOutcome::Failed, "{odd}");
        }
    }

    #[test]
    fn each_of_the_five_redirects_says_that_the_file_for_a_mac_is_there() {
        for status in [301, 302, 303, 307, 308] {
            let file = Some((status, Some(STORE.to_owned())));
            let github = FakeGitHub::new(tagged("v0.2.0"), file);
            assert_eq!(
                check_on(true, &github, "0.1.0"),
                UpdateOutcome::Newer("0.2.0".into()),
                "{status}"
            );
        }
    }

    #[test]
    fn a_mac_asks_for_its_file_once_in_a_later_release_and_windows_never() {
        let latest = format!("{RELEASES}/latest");
        let file = format!("{RELEASES}/download/v0.2.0/Banana-0.2.0-arm64.dmg");
        let asked = |mac, current| {
            let github = FakeGitHub::new(tagged("v0.2.0"), says(404));
            (check_on(mac, &github, current), github.asked())
        };
        let mac = (UpdateOutcome::NotForMac, vec![latest.clone(), file]);
        let windows = (UpdateOutcome::Newer("0.2.0".into()), vec![latest.clone()]);
        assert_eq!(asked(true, "0.1.0"), mac);
        assert_eq!(asked(false, "0.1.0"), windows);
        for current in ["0.2.0", "0.3.0"] {
            let nothing_new = (UpdateOutcome::Current, vec![latest.clone()]);
            assert_eq!(asked(true, current), nothing_new);
        }
        // And Banana itself asks as the system it runs on.
        let github = FakeGitHub::new(tagged("v0.2.0"), says(404));
        let here = (check(&github, "0.1.0"), github.asked());
        assert_eq!(
            here,
            if cfg!(target_os = "macos") {
                mac
            } else {
                windows
            }
        );
    }

    /// The script that makes the file and the question about it must agree on its name, or no Mac hears of any version.
    #[test]
    fn the_file_for_a_mac_has_the_name_that_the_script_gives_it() {
        let script = include_str!("../../../tools/macos/package.sh");
        let names: Vec<_> = script
            .lines()
            .filter_map(|line| line.trim().strip_prefix("image=$out/"))
            .collect();
        assert_eq!(names, [mac_file("$version")]);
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

    #[test]
    fn only_a_page_that_is_built_here_is_a_release_page() {
        assert!(is_release_page(&format!("{RELEASES}/tag/v0.2.0")));
        for other in [
            "",
            "/v0.2.0",
            RELEASES,
            "https://github.com/banana-music/banana/releases/tag/0.2.0",
            "https://github.com/banana-music/banana/releases/tag/v0.2.0?x=1",
            "https://github.com/banana-music/banana/releases/tag/v0.2.0/v0.2.0",
            "https://github.com/banana-music/banana/releases/download/v0.2.0",
            "https://github.com/someone/banana/releases/tag/v0.2.0",
            "http://github.com/banana-music/banana/releases/tag/v0.2.0",
        ] {
            assert!(!is_release_page(other), "{other}");
        }
    }
}
