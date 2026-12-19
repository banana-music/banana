//! The Windows entry over a throwaway key that is not the Run key, removed again, so no test can open Banana at sign in.

use std::path::Path;

use banana_host::StartupRegistration;
use banana_win32::{delete_empty_key, delete_run_value, read_run_value, write_run_value};

use crate::startup::{VALUE_NAME, WindowsStartup, command_for};

struct TestKey(String);

impl TestKey {
    fn new(name: &str) -> Self {
        Self(format!(
            "Software\\BananaTests\\Desktop\\{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ))
    }
}

impl Drop for TestKey {
    fn drop(&mut self) {
        let _ = delete_run_value(&self.0, VALUE_NAME);
        let _ = delete_empty_key(&self.0);
        let _ = delete_empty_key(r"Software\BananaTests\Desktop");
        let _ = delete_empty_key(r"Software\BananaTests");
    }
}

#[test]
fn the_command_is_the_quoted_full_path_without_a_verbatim_prefix() {
    assert_eq!(
        command_for(Path::new(r"C:\Program Files\Banana\banana.exe")),
        r#""C:\Program Files\Banana\banana.exe""#
    );
    assert_eq!(
        command_for(Path::new(r"\\?\D:\Müsik\banana.exe")),
        r#""D:\Müsik\banana.exe""#
    );
}

#[test]
fn turning_it_on_and_off_writes_and_removes_only_banana_s_value() {
    let key = TestKey::new("toggle");
    let exe = Path::new(r"C:\Apps\Banana App\banana.exe");
    let mut entry = WindowsStartup::new(&key.0, VALUE_NAME, exe);
    assert_eq!(
        entry.registered(),
        Some(false),
        "no key is off, not unknown"
    );
    write_run_value(&key.0, "Other tool", "keep").unwrap();

    entry.set(true).unwrap();
    assert_eq!(entry.registered(), Some(true));
    assert_eq!(
        read_run_value(&key.0, VALUE_NAME).unwrap().as_deref(),
        Some(r#""C:\Apps\Banana App\banana.exe""#)
    );
    entry.set(false).unwrap();
    assert_eq!(entry.registered(), Some(false));
    assert_eq!(read_run_value(&key.0, VALUE_NAME).unwrap(), None);
    entry.set(false).unwrap();
    assert_eq!(
        read_run_value(&key.0, "Other tool").unwrap().as_deref(),
        Some("keep"),
        "another program's entry is never touched"
    );
    delete_run_value(&key.0, "Other tool").unwrap();
}

#[test]
fn an_entry_that_opens_another_program_is_not_on_and_turning_on_replaces_it() {
    let key = TestKey::new("other-build");
    write_run_value(&key.0, VALUE_NAME, r#""E:\old\banana.exe""#).unwrap();
    let mut entry = WindowsStartup::new(&key.0, VALUE_NAME, Path::new(r"C:\new\banana.exe"));
    assert_eq!(entry.registered(), Some(false));
    entry.set(true).unwrap();
    assert_eq!(entry.registered(), Some(true));
    assert_eq!(
        read_run_value(&key.0, VALUE_NAME).unwrap().as_deref(),
        Some(r#""C:\new\banana.exe""#)
    );
    // The match ignores letter case, as Windows paths do.
    let shouting = WindowsStartup::new(&key.0, VALUE_NAME, Path::new(r"c:\NEW\Banana.exe"));
    assert_eq!(shouting.registered(), Some(true));
}
