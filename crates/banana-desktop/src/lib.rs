#[cfg(all(feature = "cdp-test", not(debug_assertions)))]
compile_error!("the cdp-test feature is only allowed in debug builds");

#[cfg(all(feature = "apple-dev", not(debug_assertions)))]
compile_error!("the apple-dev feature is only allowed in debug builds");

// The Apple module is reached only through `core_thread::apple_side` (and the token importer binary). Some of its parts are
// used only by tests or later work, so keep dead-code warnings quiet here.
/// The Banana account, only in builds with the `accounts` feature.
#[cfg(feature = "accounts")]
pub mod account;
#[allow(dead_code)]
pub mod apple;

pub mod addons;
#[cfg(windows)]
pub mod app_icon;
pub mod art;
mod art_again;
pub mod bridge;
pub mod config;
pub mod core_thread;
pub mod diag_log;
mod discord_rpc;
#[cfg(any(windows, target_os = "macos"))]
mod folder_watch;
pub mod library_host;
pub mod library_worker;
#[cfg(feature = "listen-together")]
pub mod listen;
pub mod listener;
mod lyrics_index;
mod lyrics_worker;
#[cfg(target_os = "macos")]
pub mod mac_alert;
#[cfg(target_os = "macos")]
pub mod mac_app_icon;
#[cfg(target_os = "macos")]
pub mod mac_dock_menu;
#[cfg(target_os = "macos")]
pub mod mac_folder;
#[cfg(target_os = "macos")]
mod mac_folder_watch;
#[cfg(target_os = "macos")]
pub mod mac_links;
#[cfg(target_os = "macos")]
pub mod mac_lock;
#[cfg(target_os = "macos")]
pub mod mac_login;
#[cfg(target_os = "macos")]
pub mod mac_menu;
#[cfg(target_os = "macos")]
pub mod mac_mini;
#[cfg(any(test, all(target_os = "macos", feature = "cdp-test")))]
pub mod mac_script;
#[cfg(target_os = "macos")]
// The same file in every request that keeps a secret on a Mac. Not every one of them uses all of it.
#[allow(dead_code)]
mod mac_secret;
#[cfg(target_os = "macos")]
pub mod mac_soundcloud;
#[cfg(target_os = "macos")]
pub mod mac_soundcloud_signin;
#[cfg(target_os = "macos")]
mod mac_tray_icon;
#[cfg(target_os = "macos")]
pub mod mac_window;
#[cfg(any(windows, target_os = "macos"))]
pub mod media;
mod online_lyrics;
#[cfg(any(windows, target_os = "macos"))]
pub mod responses;
pub mod roots;
pub mod self_update;
pub mod shell;
#[cfg(windows)]
pub mod signin_window;
pub mod soloist;
pub mod soundcloud;
pub mod soundcloud_pictures;
#[cfg(windows)]
pub mod soundcloud_signin;
#[cfg(any(windows, target_os = "macos"))]
mod soundcloud_signin_rules;
#[cfg(windows)]
pub mod spotify_signin;
pub mod start_watch;
#[cfg(windows)]
pub mod startup;
#[cfg(windows)]
pub mod taskbar;
pub mod theme_gallery;
pub mod themes;
#[cfg(any(windows, target_os = "macos"))]
pub mod tray;
pub mod update_check;
#[cfg(windows)]
pub mod window_mode;

#[cfg(test)]
mod art_tests;
#[cfg(test)]
mod asset_tests;
#[cfg(test)]
mod library_tests;
#[cfg(test)]
mod roots_tests;
#[cfg(all(test, windows))]
mod startup_tests;
#[cfg(test)]
mod tests;
