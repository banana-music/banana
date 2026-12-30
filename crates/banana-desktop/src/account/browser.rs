//! Opens the website's own pages in the listener's browser: the sign-in, a person's page and the friends. None of them ever
//! shows in a window of Banana.

use super::Site;
#[cfg(target_os = "macos")]
use crate::mac_links::LinkOpener;

/// On a Mac it opens at most one page a second, so keep one for the run. A sign-in must not be left out: it has its own.
#[derive(Debug, Default)]
pub struct Browser {
    #[cfg(target_os = "macos")]
    links: LinkOpener,
}

impl Browser {
    /// Opens `url`, a page of `site`. False when no browser was asked for it.
    #[cfg(target_os = "macos")]
    pub fn open(&mut self, site: &Site, url: &str) -> bool {
        self.links.open_site(&site.base, url).unwrap_or(false)
    }

    #[cfg(not(target_os = "macos"))]
    pub fn open(&mut self, _: &Site, url: &str) -> bool {
        banana_win32::open_https_url(url).is_ok()
    }
}
