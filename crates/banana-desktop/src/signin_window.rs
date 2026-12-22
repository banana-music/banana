//! Pieces shared by Banana's service sign-in windows: the app icon, a size that fits the monitor, and whether a left
//! behind profile is free to delete.

use crate::shell::APP_ICON_ORDINAL;
use std::io;
use std::path::Path;
use std::time::Duration;
use tao::dpi::PhysicalSize;
use tao::platform::windows::IconExtWindows;
use tao::window::{Icon, Window};

/// Deletes at start-up a sign-in profile left behind, trying for about a second. The lock file goes first before every
/// try, so a profile a web view takes up meanwhile is left alone. A missing folder is already clean.
pub fn remove_leftover_profile(profile: &Path) -> io::Result<()> {
    remove_unused(profile, |path| std::fs::remove_dir_all(path))
}

fn remove_unused(
    profile: &Path,
    mut remove: impl FnMut(&Path) -> io::Result<()>,
) -> io::Result<()> {
    if !profile.exists() {
        return Ok(());
    }
    let mut last = Ok(());
    for _ in 0..20 {
        remove_leftover_lock(profile)?;
        match remove(profile) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => last = Err(error),
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    last
}

/// Removes `EBWebView\lockfile` from a sign-in profile. The browser process holds that file open while it uses the
/// profile, so an error means: leave the whole folder alone. That covers a second Banana in another Windows session of
/// the same account, which the single instance check does not see.
fn remove_leftover_lock(profile: &Path) -> io::Result<()> {
    match std::fs::remove_file(profile.join("EBWebView").join("lockfile")) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Banana's app icon, the same one as the main window. A build without the embedded icon gets `None` and keeps the
/// default.
pub fn app_icon() -> Option<Icon> {
    Icon::from_resource(APP_ICON_ORDINAL, None).ok()
}

/// The physical inner size for `logical` at `scale`, shrunk so the outer window (inner plus `chrome`) stays inside a
/// work area of `work` physical pixels. With no work area the full size is kept.
pub fn fitted_inner_size(
    logical: (f64, f64),
    scale: f64,
    work: Option<(i32, i32)>,
    chrome: (u32, u32),
) -> PhysicalSize<u32> {
    let physical = |value: f64| (value * scale).round().max(1.0) as u32;
    let fit = |desired: u32, work: Option<i32>, chrome: u32| {
        work.and_then(|work| u32::try_from(work).ok())
            .map(|work| work.saturating_sub(chrome).max(1))
            .map_or(desired, |fit| desired.min(fit))
    };
    PhysicalSize::new(
        fit(physical(logical.0), work.map(|(w, _)| w), chrome.0),
        fit(physical(logical.1), work.map(|(_, h)| h), chrome.1),
    )
}

/// Sets `window` to `logical` inner size, shrunk to the work area of the monitor it is on.
pub fn fit_to_work_area(window: &Window, logical: (f64, f64)) {
    let inner = window.inner_size();
    let outer = window.outer_size();
    let chrome = (
        outer.width.saturating_sub(inner.width),
        outer.height.saturating_sub(inner.height),
    );
    let work = banana_win32::work_area::of_window(window)
        .map(|(left, top, right, bottom)| (right - left, bottom - top));
    let fitted = fitted_inner_size(logical, window.scale_factor(), work, chrome);
    if fitted != inner {
        window.set_inner_size(fitted);
    }
}

#[cfg(test)]
mod tests {
    use super::{fitted_inner_size, remove_unused};
    use tao::dpi::PhysicalSize;

    #[cfg(windows)]
    #[test]
    fn a_profile_taken_into_use_between_two_tries_is_left_alone() {
        use std::io;
        use std::os::windows::fs::OpenOptionsExt;

        let profile =
            std::env::temp_dir().join(format!("banana-signin-retry-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&profile);
        std::fs::create_dir_all(profile.join("EBWebView")).unwrap();
        let mut held = None;
        let mut tries = 0;
        // The first delete fails, and a web view takes the profile up before the next one.
        let result = remove_unused(&profile, |path| {
            tries += 1;
            held = Some(
                std::fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .share_mode(0)
                    .open(path.join("EBWebView").join("lockfile"))?,
            );
            Err(io::Error::other("busy"))
        });
        assert!(result.is_err());
        assert_eq!(tries, 1, "no second delete of a profile in use");
        drop(held);
        std::fs::remove_dir_all(&profile).unwrap();
    }

    #[test]
    fn the_size_shrinks_only_to_fit_the_work_area() {
        // 1080p at 100%: 1000x800 plus 16x39 of frame fits a 1920x1040 work area.
        assert_eq!(
            fitted_inner_size((1000.0, 800.0), 1.0, Some((1920, 1040)), (16, 39)),
            PhysicalSize::new(1000, 800)
        );
        // 1080p at 150%: 1500x1200 is too tall for 1032 pixels, so the height gives way.
        assert_eq!(
            fitted_inner_size((1000.0, 800.0), 1.5, Some((1920, 1032)), (22, 45)),
            PhysicalSize::new(1500, 987)
        );
        // A narrow portrait screen also takes in the width.
        assert_eq!(
            fitted_inner_size((1000.0, 800.0), 1.0, Some((864, 1488)), (16, 39)),
            PhysicalSize::new(848, 800)
        );
        assert_eq!(
            fitted_inner_size((1000.0, 800.0), 1.25, None, (16, 39)),
            PhysicalSize::new(1250, 1000)
        );
    }
}
