//! Round trips through the real registry, under a throwaway key that is not the Run key and is removed again.
//! Nothing here can start Banana at sign in: the Run key is never opened.

use crate::startup::{
    RUN_KEY, delete_empty_key, delete_run_value, read_run_value, write_run_value,
};

/// A key no real Banana build uses, unique per test and per run, removed on drop even when the test fails.
struct TestKey(String);

impl TestKey {
    fn new(name: &str) -> Self {
        Self(format!(
            "Software\\BananaTests\\Startup\\{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ))
    }
}

impl Drop for TestKey {
    fn drop(&mut self) {
        let _ = delete_run_value(&self.0, "Banana");
        let _ = delete_empty_key(&self.0);
        // The empty parents too; Windows refuses while another test's key is still inside, which is fine.
        let _ = delete_empty_key(r"Software\BananaTests\Startup");
        let _ = delete_empty_key(r"Software\BananaTests");
    }
}

#[test]
fn a_value_round_trips_and_is_replaced() {
    let key = TestKey::new("round-trip");
    assert_eq!(read_run_value(&key.0, "Banana").unwrap(), None);
    let first = r#""C:\Program Files\Banana\banana.exe""#;
    write_run_value(&key.0, "Banana", first).unwrap();
    assert_eq!(
        read_run_value(&key.0, "Banana").unwrap().as_deref(),
        Some(first)
    );
    let second = r#""D:\Müsik und mehr\banana.exe""#;
    write_run_value(&key.0, "Banana", second).unwrap();
    assert_eq!(
        read_run_value(&key.0, "Banana").unwrap().as_deref(),
        Some(second)
    );
}

#[test]
fn deleting_removes_the_value_and_says_so_only_once() {
    let key = TestKey::new("delete");
    assert!(
        !delete_run_value(&key.0, "Banana").unwrap(),
        "no key at all is not an error"
    );
    write_run_value(&key.0, "Banana", "x").unwrap();
    write_run_value(&key.0, "Other", "keep").unwrap();
    assert!(delete_run_value(&key.0, "Banana").unwrap());
    assert!(!delete_run_value(&key.0, "Banana").unwrap());
    assert_eq!(read_run_value(&key.0, "Banana").unwrap(), None);
    assert_eq!(
        read_run_value(&key.0, "Other").unwrap().as_deref(),
        Some("keep"),
        "another program's value is untouched"
    );
    delete_run_value(&key.0, "Other").unwrap();
}

#[test]
fn bad_names_and_values_are_refused_before_the_registry_is_called() {
    let key = TestKey::new("refused");
    assert!(write_run_value(&key.0, "", "x").is_err());
    assert!(write_run_value(&key.0, "Banana", "").is_err());
    assert!(write_run_value(&key.0, "Banana", "a\0b").is_err());
    assert!(write_run_value(&key.0, "Banana", &"x".repeat(5000)).is_err());
    assert!(read_run_value("", "Banana").is_err());
}

#[test]
fn the_run_key_constant_is_the_per_user_one_and_the_key_remover_refuses_it() {
    assert!(RUN_KEY.starts_with(r"Software\Microsoft\Windows\CurrentVersion\Run"));
    assert!(delete_empty_key(RUN_KEY).is_err());
    assert!(delete_empty_key(r"Software\Microsoft\Windows\CurrentVersion").is_err());
    assert!(delete_empty_key(r"software\microsoft\windows\currentversion\run").is_err());
}
