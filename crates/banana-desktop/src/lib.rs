#[cfg(all(feature = "cdp-test", not(debug_assertions)))]
compile_error!("the cdp-test feature is only allowed in debug builds");

pub mod bridge;
pub mod config;
pub mod core_thread;
#[cfg(windows)]
pub mod media;
pub mod shell;
#[cfg(windows)]
pub mod tray;

#[cfg(test)]
mod tests;
