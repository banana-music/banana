//! Embeds the Windows icons into the executable.
//!
//! `banana.rc` holds two icon resources, found at runtime by ordinal:
//! 1 is the yellow app icon (Explorer, window, taskbar, Alt+Tab) and 2 is the
//! dark tile used by the tray.
// A build script talks to Cargo through stdout, so the print lint does not apply.
#![allow(clippy::print_stdout)]

#[cfg(windows)]
const ICONS: [&str; 2] = [
    "../../assets/brand/app-icons/windows/icon-yellow.ico",
    "../../assets/brand/app-icons/windows/icon-dark.ico",
];

#[cfg(windows)]
fn main() {
    println!("cargo:rerun-if-changed=banana.rc");
    for icon in ICONS {
        println!("cargo:rerun-if-changed={icon}");
        assert!(
            std::path::Path::new(icon).is_file(),
            "banana-desktop: the icon file {icon} is missing. banana.rc needs it to embed the app icon.",
        );
    }
    embed_resource::compile("banana.rc", embed_resource::NONE)
        .manifest_required()
        .expect("banana-desktop: could not compile banana.rc into the executable");
}

#[cfg(not(windows))]
fn main() {}
