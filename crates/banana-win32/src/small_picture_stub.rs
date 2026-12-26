//! Stand-in where Windows' picture codecs are missing: no copy is made, and covers are shown as they are.

pub fn small_jpeg(_picture: &[u8], _edge: u32) -> Option<Vec<u8>> {
    None
}
