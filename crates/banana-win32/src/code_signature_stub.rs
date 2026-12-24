//! Code signatures exist only on Windows.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct HeldFile {
    _file: File,
    path: PathBuf,
}

impl HeldFile {
    pub fn open(path: &Path) -> io::Result<Self> {
        Ok(Self {
            _file: File::open(path)?,
            path: path.to_path_buf(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signer {
    pub organization: String,
    pub country: String,
}

pub fn verified_signer(_held: &HeldFile) -> io::Result<Signer> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "code signatures are checked only on Windows",
    ))
}
