//! Opens the page's links, the account's pages on Banana's website, the sign-in address of an add-on and Spotify's two pages
//! for Soloist in the listener's browser on macOS, and the themes folder in the Finder.

use crate::{config, themes, update_check};
use banana_ipc::SoloistPage;
use std::{
    ffi::OsStr,
    io,
    path::Path,
    process::{Command, ExitStatus, Stdio},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// The system's own program for this. It hands an address to the default browser, and a folder to the Finder.
const OPEN: &str = "/usr/bin/open";

/// The shortest time between two links, so a page cannot flood the browser.
const PAUSE: Duration = Duration::from_secs(1);

/// The thread that waits for a started program and gives back how it ended.
type Waiting = JoinHandle<io::Result<ExitStatus>>;

/// Opens links outside Banana, at most one a second. Keep one for the whole run: it remembers when it last opened a link.
#[derive(Debug, Default)]
pub struct LinkOpener {
    last: Option<Instant>,
}

impl LinkOpener {
    /// Opens `uri` in the default browser, never in a Banana window, and does not wait for it. An address that
    /// [`config::external_link`] does not list opens only if it is a release page built by Banana. A second link
    /// within a second opens nothing.
    pub fn open(&mut self, uri: &str) -> io::Result<()> {
        self.open_with(Path::new(OPEN), uri, Instant::now())
            .map(drop)
    }

    /// The same for one of Spotify's two pages for Soloist. The page names the step, never an address.
    pub fn open_soloist_page(&mut self, page: SoloistPage) -> io::Result<()> {
        self.open_soloist_page_with(Path::new(OPEN), page, Instant::now())
            .map(drop)
    }

    fn open_soloist_page_with(
        &mut self,
        program: &Path,
        page: SoloistPage,
        now: Instant,
    ) -> io::Result<Option<Waiting>> {
        self.open_checked(program, Some(config::soloist_page(page)), now)
    }

    /// The same for a page of Banana's website: the sign-in to an account, a person's page and the friends. `site` is where the
    /// build says the website is, and an address anywhere else opens nothing. True when the browser was asked, because a
    /// sign-in waits for it.
    #[cfg(feature = "accounts")]
    pub fn open_site(&mut self, site: &str, uri: &str) -> io::Result<bool> {
        #[cfg(not(test))]
        let program = Path::new(OPEN);
        // No test opens a browser, whichever way it gets here.
        #[cfg(test)]
        let program = &tests::STAND_IN
            .with_borrow(Clone::clone)
            .unwrap_or_default();
        self.open_site_with(program, site, uri, Instant::now())
            .map(|started| started.is_some())
    }

    #[cfg(feature = "accounts")]
    fn open_site_with(
        &mut self,
        program: &Path,
        site: &str,
        uri: &str,
        now: Instant,
    ) -> io::Result<Option<Waiting>> {
        let of_the_site = banana_addon::is_sign_in_url(site)
            && uri
                .strip_prefix(site)
                .is_some_and(|page| page.starts_with('/'))
            && banana_addon::is_sign_in_url(uri);
        if !of_the_site || !self.takes_turn(now) {
            return Ok(None);
        }
        start(program, uri.as_ref()).map(Some)
    }

    /// Shows the themes folder of `data_dir` in the Finder, and makes it first when it isn't there. It takes turns with the
    /// links. The page names no path.
    pub fn open_themes_folder(&mut self, data_dir: &Path) -> io::Result<()> {
        self.open_themes_folder_with(Path::new(OPEN), data_dir, Instant::now())
            .map(drop)
    }

    fn open_themes_folder_with(
        &mut self,
        program: &Path,
        data_dir: &Path,
        now: Instant,
    ) -> io::Result<Option<Waiting>> {
        if !self.takes_turn(now) {
            return Ok(None);
        }
        let folder = themes::folder(data_dir)?;
        start(program, folder.as_os_str()).map(Some)
    }

    /// [`open`](Self::open) for the address where the listener signs in to an add-on. The add-on chose it, so it is on no list. It has
    /// to pass [`banana_addon::is_sign_in_url`], as on Windows: HTTPS, a normal host name and plain characters only.
    pub fn open_sign_in(&mut self, uri: &str) -> io::Result<()> {
        self.open_sign_in_with(Path::new(OPEN), uri, Instant::now())
            .map(drop)
    }

    /// [`open`](Self::open) with the program and the time given, so a test never opens a browser. `None` means that
    /// nothing was started. An address that is not listed leaves the turn to the next link.
    fn open_with(
        &mut self,
        program: &Path,
        uri: &str,
        now: Instant,
    ) -> io::Result<Option<Waiting>> {
        let release = update_check::is_release_page(uri).then_some(uri);
        self.open_checked(program, config::external_link(uri).or(release), now)
    }

    fn open_sign_in_with(
        &mut self,
        program: &Path,
        uri: &str,
        now: Instant,
    ) -> io::Result<Option<Waiting>> {
        let address = banana_addon::is_sign_in_url(uri).then_some(uri);
        self.open_checked(program, address, now)
    }

    fn open_checked(
        &mut self,
        program: &Path,
        link: Option<&str>,
        now: Instant,
    ) -> io::Result<Option<Waiting>> {
        match link {
            Some(link) if self.takes_turn(now) => start(program, link.as_ref()).map(Some),
            _ => Ok(None),
        }
    }

    /// Whether something may open now. If so, that was the turn, and the next one comes after [`PAUSE`].
    fn takes_turn(&mut self, now: Instant) -> bool {
        let too_soon = self
            .last
            .is_some_and(|at| now.saturating_duration_since(at) < PAUSE);
        if !too_soon {
            self.last = Some(now);
        }
        !too_soon
    }
}

/// Starts `program` with `target` as its only argument. No shell reads the address or the path, so nothing in it can turn into
/// a command or a second argument.
fn start(program: &Path, target: &OsStr) -> io::Result<Waiting> {
    // Every process start in Banana holds this. Only Windows needs it.
    let _guard = banana_win32::spawn_guard();
    let mut child = Command::new(program)
        .arg(target)
        // When the current folder has a file named like the address, `open` asks which of the two is meant. With nothing
        // to read it gives up, so it never picks the file.
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // A process that ended stays in the system's list until its parent asks how it went. The window's thread must not
    // wait for that, so a short thread does.
    thread::Builder::new()
        .name("link-open".into())
        .spawn(move || child.wait())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::{
        fs::{self, Permissions},
        os::unix::fs::PermissionsExt,
        path::PathBuf,
    };

    const SONG: &str = "https://soundcloud.com/some-artist/some-song";
    #[cfg(feature = "accounts")]
    const SITE: &str = "https://banana.example";

    #[cfg(feature = "accounts")]
    thread_local! {
        /// What opens the website's pages in place of `open` for a test on this thread. Without one nothing can start.
        pub(super) static STAND_IN: std::cell::RefCell<Option<PathBuf>> =
            const { std::cell::RefCell::new(None) };
    }

    /// Stands in for `open` in a folder of its own. It only writes down how many arguments it got, and each of them.
    pub(crate) struct FakeOpen(PathBuf);

    impl FakeOpen {
        pub(crate) fn new(tag: &str) -> Self {
            Self::with_script(tag, "printf '%s\\n' \"$#\" \"$@\" >> \"$0.calls\"")
        }

        /// Opens the website's pages from here on, for this thread only.
        #[cfg(feature = "accounts")]
        pub(crate) fn takes_the_place(&self) {
            STAND_IN.set(Some(self.program()));
        }

        /// What it wrote down, once it has: for a page that opened with nobody to say when the program ended.
        #[cfg(feature = "accounts")]
        pub(crate) fn asked(&self) -> String {
            let until = Instant::now() + Duration::from_secs(10);
            while Instant::now() < until && self.calls().lines().count() < 2 {
                thread::sleep(Duration::from_millis(10));
            }
            self.calls()
        }

        fn with_script(tag: &str, script: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("banana-links-{}-{tag}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let fake = Self(dir);
            fs::write(fake.program(), format!("#!/bin/sh\n{script}\n")).unwrap();
            fs::set_permissions(fake.program(), Permissions::from_mode(0o700)).unwrap();
            fake
        }

        fn program(&self) -> PathBuf {
            self.0.join("open")
        }

        fn calls(&self) -> String {
            fs::read_to_string(self.0.join("open.calls")).unwrap_or_default()
        }
    }

    impl Drop for FakeOpen {
        fn drop(&mut self) {
            // A test that fails may have just started it. macOS still looks at the file then, so it stays.
            if !thread::panicking() {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
    }

    /// Whether the program started, ran to its end and was taken off the system's list.
    fn ran(started: Option<Waiting>) -> bool {
        started.is_some_and(|waiting| waiting.join().unwrap().unwrap().success())
    }

    #[test]
    fn an_address_that_is_not_listed_opens_nothing_and_leaves_the_turn() {
        let fake = FakeOpen::new("unlisted");
        let mut links = LinkOpener::default();
        let now = Instant::now();
        for uri in [
            "",
            "-a",
            "http://soundcloud.com/some-artist/some-song",
            "https://example.com/",
            "https://github.com/banana-music/banana/releases/tag/v0.2.0?x=1",
            "https://github.com/someone/banana/releases/tag/v0.2.0",
            "https://soundcloud.com/some-artist/some-song -a Calculator",
            "file:///System/Applications/Calculator.app",
            "/System/Applications/Calculator.app",
        ] {
            let started = links.open_with(&fake.program(), uri, now).unwrap();
            assert!(started.is_none(), "{uri:?}");
        }
        assert_eq!(fake.calls(), "");

        assert!(ran(links.open_with(&fake.program(), SONG, now).unwrap()));
        assert_eq!(fake.calls(), format!("1\n{SONG}\n"));
    }

    #[test]
    fn the_page_of_a_release_opens_and_the_page_cannot_ask_for_it() {
        let page = update_check::release_page("0.2.0").unwrap();
        let fake = FakeOpen::new("release");
        let started = LinkOpener::default().open_with(&fake.program(), &page, Instant::now());
        assert!(ran(started.unwrap()));
        assert_eq!(fake.calls(), format!("1\n{page}\n"));
        assert_eq!(config::external_link(&page), None);
    }

    #[test]
    fn a_page_for_soloist_opens_at_its_fixed_address() {
        for (page, address) in [
            (
                SoloistPage::Download,
                "https://developer.spotify.com/documentation/soloist/reference/downloads-and-updates",
            ),
            (SoloistPage::Key, "https://developer.spotify.com/dashboard"),
        ] {
            let fake = FakeOpen::new("soloist");
            let mut links = LinkOpener::default();
            let now = Instant::now();
            let started = links.open_soloist_page_with(&fake.program(), page, now);
            assert!(ran(started.unwrap()), "{page:?}");
            assert_eq!(fake.calls(), format!("1\n{address}\n"));
            // At most one a second, as every other link.
            let again = links.open_soloist_page_with(&fake.program(), page, now);
            assert!(again.unwrap().is_none(), "{page:?}");
            // The page itself cannot go there as a link.
            assert_eq!(config::external_link(address), None);
        }
    }

    /// Through `open` itself, with the real program. No app opens this address, and its NUL keeps the program from even
    /// starting, so nothing shows up when this test fails.
    #[test]
    fn open_asks_the_list_before_it_starts_anything() {
        let mut links = LinkOpener::default();
        links.open("nothing-opens-this:\0").unwrap();
        links.open_sign_in("nothing-opens-this:\0").unwrap();
        assert!(links.last.is_none());
    }

    #[cfg(feature = "accounts")]
    #[test]
    fn an_account_opens_pages_of_the_website_and_nothing_else() {
        let fake = FakeOpen::new("site");
        let mut links = LinkOpener::default();
        let now = Instant::now();
        for (site, uri) in [
            (SITE, ""),
            (SITE, "-a"),
            (SITE, SONG),
            (SITE, "https://banana.example.evil.test/u/ana"),
            (SITE, "https://banana.example@evil.test/u/ana"),
            (SITE, "https://banana.example:8443/u/ana"),
            (SITE, "http://banana.example/u/ana"),
            (SITE, "https://banana.example/u/ana -a Calculator"),
            (SITE, "https://banana.example/u/ana\n"),
            (SITE, "file:///System/Applications/Calculator.app"),
            // A website that is none lets nothing through.
            ("", "https://evil.test/u/ana"),
            ("", "/System/Applications/Calculator.app"),
            ("https:", "https://evil.test/u/ana"),
            ("http://localhost:8080", "http://localhost:8080/u/ana"),
        ] {
            let started = links.open_site_with(&fake.program(), site, uri, now);
            assert!(started.unwrap().is_none(), "{site:?} {uri:?}");
        }
        assert_eq!(fake.calls(), "");

        let page = "https://banana.example/connect?client=banana-desktop&challenge=a-_b&port=5012&device=Mac";
        let started = links.open_site_with(&fake.program(), SITE, page, now);
        assert!(ran(started.unwrap()));
        assert_eq!(fake.calls(), format!("1\n{page}\n"));
        // At most one a second, as every other link.
        let again = links.open_site_with(&fake.program(), SITE, page, now);
        assert!(again.unwrap().is_none());
        // The page itself cannot go there as a link.
        assert_eq!(config::external_link(page), None);
    }

    /// A sign-in waits ten minutes for the browser, so it has to know when none was asked.
    #[cfg(feature = "accounts")]
    #[test]
    fn whoever_opens_a_page_of_the_website_hears_whether_it_opened() {
        let page = "https://banana.example/friends";
        assert!(LinkOpener::default().open_site(SITE, page).is_err());

        let fake = FakeOpen::new("site-hears");
        fake.takes_the_place();
        let mut links = LinkOpener::default();
        assert!(!links.open_site(SITE, "https://example.com/").unwrap());
        let opened = links.open_site(SITE, page).unwrap();
        assert_eq!(fake.asked(), format!("1\n{page}\n"));
        assert!(opened);
        assert!(!links.open_site(SITE, page).unwrap());
    }

    #[test]
    fn a_sign_in_opens_the_address_of_an_add_on_and_the_list_of_links_stays_as_it_is() {
        const SIGN_IN: &str = "https://sign-in.example.com/pair?code=ABCD-1234";
        let fake = FakeOpen::new("sign-in");
        let mut links = LinkOpener::default();
        let now = Instant::now();
        for uri in [
            "",
            "-a",
            "http://sign-in.example.com/pair",
            "https://localhost/pair",
            "https://someone@sign-in.example.com/pair",
            "https://sign-in.example.com/pair -a Calculator",
            "https://sign-in.example.com/pair\n",
            "file:///System/Applications/Calculator.app",
            "/System/Applications/Calculator.app",
        ] {
            let started = links.open_sign_in_with(&fake.program(), uri, now).unwrap();
            assert!(started.is_none(), "{uri:?}");
        }
        // A link of the page does not get there.
        let as_link = links.open_with(&fake.program(), SIGN_IN, now).unwrap();
        assert!(as_link.is_none());
        assert_eq!(fake.calls(), "");

        let mut sign_in = |millis| {
            let now = now + Duration::from_millis(millis);
            links
                .open_sign_in_with(&fake.program(), SIGN_IN, now)
                .unwrap()
        };
        assert!(ran(sign_in(0)));
        assert!(sign_in(999).is_none());
        assert!(ran(sign_in(1000)));
        // Both kinds take turns: one second counts for all that opens.
        let link = links.open_with(&fake.program(), SONG, now + Duration::from_millis(1500));
        assert!(link.unwrap().is_none());
        assert_eq!(fake.calls(), format!("1\n{SIGN_IN}\n").repeat(2));
    }

    #[test]
    fn links_open_at_most_once_a_second() {
        let fake = FakeOpen::new("pace");
        let mut links = LinkOpener::default();
        let first = Instant::now();
        let mut open_after = |millis| {
            let now = first + Duration::from_millis(millis);
            links.open_with(&fake.program(), SONG, now).unwrap()
        };
        assert!(ran(open_after(0)));
        assert!(open_after(0).is_none());
        assert!(open_after(999).is_none());
        // The second counts from the link that opened, not from the ones that had to wait.
        assert!(ran(open_after(1000)));
        assert!(open_after(1999).is_none());
        assert_eq!(fake.calls(), format!("1\n{SONG}\n").repeat(2));
    }

    #[test]
    fn the_address_arrives_whole_and_as_one_argument() {
        let fake = FakeOpen::new("whole");
        let address = "https://example.com/a b?c=$HOME&d=`id`;e='f'\"g\"*\\ -a Calculator";
        assert!(ran(Some(start(&fake.program(), address.as_ref()).unwrap())));
        assert_eq!(fake.calls(), format!("1\n{address}\n"));
    }

    /// The Finder gets the folder itself, by its whole path, and what the listener keeps in it stays.
    #[test]
    fn the_themes_folder_is_made_once_and_opens_in_its_turn() {
        let fake = FakeOpen::new("themes");
        let data = fake.0.join("Application Support");
        let folder = data.join(themes::THEMES_DIR);
        let mut links = LinkOpener::default();
        let now = Instant::now();
        let mut open_after = |millis| {
            let now = now + Duration::from_millis(millis);
            links
                .open_themes_folder_with(&fake.program(), &data, now)
                .unwrap()
        };
        assert!(ran(open_after(0)));
        assert!(folder.is_dir());
        fs::write(folder.join("mine.txt"), "x").unwrap();
        assert!(open_after(999).is_none());
        assert!(ran(open_after(1000)));
        assert!(folder.join("mine.txt").is_file());
        assert_eq!(fake.calls(), format!("1\n{}\n", folder.display()).repeat(2));
        // One second counts for all that opens.
        let link = links.open_with(&fake.program(), SONG, now + Duration::from_millis(1500));
        assert!(link.unwrap().is_none());
    }

    #[test]
    fn a_themes_folder_that_cannot_be_made_opens_nothing() {
        let fake = FakeOpen::new("no-themes");
        let file = fake.0.join("a file");
        fs::write(&file, "").unwrap();
        let mut links = LinkOpener::default();
        let failed = links.open_themes_folder_with(&fake.program(), &file, Instant::now());
        assert!(failed.is_err());
        assert_eq!(fake.calls(), "");
    }

    /// The stand-in runs until the test lets it end, and gives up with an error after about ten seconds.
    #[test]
    fn a_link_does_not_wait_for_the_program_to_end() {
        let fake = FakeOpen::with_script(
            "slow",
            "n=0\nuntil [ -e \"$0.end\" ]; do n=$((n + 1)); [ $n -lt 200 ] || exit 1; sleep 0.05; done",
        );
        let started = LinkOpener::default()
            .open_with(&fake.program(), SONG, Instant::now())
            .unwrap();
        fs::write(fake.0.join("open.end"), "").unwrap();
        assert!(ran(started));
    }

    #[test]
    fn a_program_that_is_missing_is_an_error_and_the_next_link_opens() {
        let fake = FakeOpen::new("missing");
        let mut links = LinkOpener::default();
        let now = Instant::now();
        let failed = links.open_with(&fake.0.join("nothing-here"), SONG, now);
        assert_eq!(failed.unwrap_err().kind(), io::ErrorKind::NotFound);

        let later = now + PAUSE;
        assert!(ran(links.open_with(&fake.program(), SONG, later).unwrap()));
    }

    #[test]
    fn the_program_is_the_one_macos_ships() {
        assert_eq!(OPEN, "/usr/bin/open");
        assert!(Path::new(OPEN).is_file());
    }
}
