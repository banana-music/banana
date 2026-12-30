//! Files whose content is not on this computer.

use std::fs::Metadata;

/// Whether macOS keeps only the name, size and date of a file here, and its content in iCloud Drive or another cloud.
/// Reading such a file makes macOS download it. Always false on other systems.
#[cfg(target_os = "macos")]
pub fn only_in_cloud(metadata: &Metadata) -> bool {
    dataless(std::os::macos::fs::MetadataExt::st_flags(metadata))
}

#[cfg(not(target_os = "macos"))]
pub fn only_in_cloud(_metadata: &Metadata) -> bool {
    false
}

#[cfg(target_os = "macos")]
fn dataless(flags: u32) -> bool {
    /// `SF_DATALESS` in `sys/stat.h`.
    const DATALESS: u32 = 0x4000_0000;
    flags & DATALESS != 0
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::dataless;

    /// The system does not let a program set the mark, so the flags are made here.
    #[test]
    fn the_mark_of_a_file_in_the_cloud_is_the_one_macos_sets() {
        assert!(dataless(0x4000_0000));
        assert!(dataless(0x4000_0020), "beside another mark");
        // Hidden, compressed, and restricted by the system.
        assert!(!dataless(0x8000 | 0x20 | 0x0008_0000));
    }
}
