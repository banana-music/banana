//! The local playback checkpoint lives separately from preferences.

use crate::{FileBackend, PrefsBackend};
use banana_core::session::ResumeState;
use serde::{Deserialize, Serialize};
use std::{io, path::Path};

pub const RESUME_QUEUE_CAP: usize = 5_000;
const MAX_BYTES: usize = 192 * 1024;
const VERSION: u16 = 1;

#[derive(Deserialize, Serialize)]
struct Document {
    version: u16,
    #[serde(flatten)]
    state: ResumeState,
}

pub fn resume_backend(data_dir: &Path) -> FileBackend {
    FileBackend::with_max_bytes(data_dir.join("playback.json"), MAX_BYTES)
}

pub fn load_resume(backend: &dyn PrefsBackend) -> Option<ResumeState> {
    let bytes = backend.read().ok()??;
    if bytes.len() > MAX_BYTES {
        return None;
    }
    let document: Document = serde_json::from_slice(&bytes).ok()?;
    (document.version == VERSION && document.state.up_next.len() <= RESUME_QUEUE_CAP)
        .then_some(document.state)
}

pub fn save_resume(backend: &mut dyn PrefsBackend, state: &ResumeState) -> io::Result<()> {
    if state.up_next.len() > RESUME_QUEUE_CAP {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "playback queue exceeds its limit",
        ));
    }
    let bytes = serde_json::to_vec(&Document {
        version: VERSION,
        state: state.clone(),
    })?;
    backend.write_atomic(&bytes)
}
