//! Non-Windows stub for SoundCloud OAuth callback delivery.

use std::io;

pub const SOUNDCLOUD_CALLBACK_PREFIX: &str = "banana://soundcloud/callback?";
pub const MAX_CALLBACK_BYTES: usize = 8192;

pub fn is_soundcloud_callback(value: &str) -> bool {
    value.starts_with(SOUNDCLOUD_CALLBACK_PREFIX)
        && value.len() <= MAX_CALLBACK_BYTES
        && !value.chars().any(char::is_control)
}

pub fn extract_callback_arg<I>(args: I) -> Option<String>
where
    I: IntoIterator<Item = String>,
{
    args.into_iter()
        .skip(1)
        .find(|arg| is_soundcloud_callback(arg))
}

pub fn send_callback_to_primary(_app_id: &str, _callback: &str) -> bool {
    false
}

#[derive(Debug)]
pub struct CallbackListener;

impl CallbackListener {
    pub fn start(
        _app_id: &str,
        _on_callback: impl FnMut(String) + Send + 'static,
    ) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "callback listener requires Windows",
        ))
    }
}
