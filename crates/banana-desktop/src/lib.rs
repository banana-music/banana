#[cfg(all(feature = "cdp-test", not(debug_assertions)))]
compile_error!("the cdp-test feature is only allowed in debug builds");

pub mod bridge;
pub mod config;
pub mod core_thread;

#[cfg(test)]
mod tests;
