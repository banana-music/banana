//! Placeholder for the kill-on-close job where there is neither the one of Windows nor the group of a Mac.

use std::io;
use std::process::Child;

/// Non-Windows placeholder: there is no job object, so creating one reports the platform as unsupported.
#[derive(Debug)]
pub struct KillOnCloseJob;

impl KillOnCloseJob {
    pub fn new() -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "job objects exist only on Windows",
        ))
    }

    pub fn process_ids(&self) -> io::Result<Vec<u32>> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "job objects exist only on Windows",
        ))
    }

    pub fn assign(&self, _child: &Child) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "job objects exist only on Windows",
        ))
    }
}
