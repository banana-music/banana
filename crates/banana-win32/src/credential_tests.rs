//! Round trips through the real Credential Manager, under test-only targets that each test removes again.

use crate::credential::{
    MAX_CREDENTIAL_BYTES, delete_generic_credential, read_generic_credential,
    write_generic_credential,
};

/// A target no real Banana build uses, unique per test and per run, removed on drop even when the test fails.
struct TestTarget(String);

impl TestTarget {
    fn new(name: &str) -> Self {
        let target = format!(
            "Banana/Test/{name}/{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        );
        Self(target)
    }
}

impl Drop for TestTarget {
    fn drop(&mut self) {
        let _ = delete_generic_credential(&self.0);
    }
}

#[test]
fn write_read_replace_and_delete_round_trip() {
    let target = TestTarget::new("round-trip");
    assert!(read_generic_credential(&target.0).expect("read").is_none());

    write_generic_credential(&target.0, "Banana test", b"first value").expect("write");
    let value = read_generic_credential(&target.0)
        .expect("read")
        .expect("present");
    assert_eq!(value.as_slice(), b"first value");

    write_generic_credential(&target.0, "Banana test", b"second").expect("replace");
    let value = read_generic_credential(&target.0)
        .expect("read")
        .expect("present");
    assert_eq!(value.as_slice(), b"second");

    assert!(delete_generic_credential(&target.0).expect("delete"));
    assert!(read_generic_credential(&target.0).expect("read").is_none());
    assert!(!delete_generic_credential(&target.0).expect("delete again"));
}

#[test]
fn the_largest_value_fits_and_a_larger_one_is_refused() {
    let target = TestTarget::new("size");
    let big = vec![b'a'; MAX_CREDENTIAL_BYTES];
    write_generic_credential(&target.0, "", &big).expect("largest value");
    let value = read_generic_credential(&target.0)
        .expect("read")
        .expect("present");
    assert_eq!(value.len(), MAX_CREDENTIAL_BYTES);

    let error = write_generic_credential(&target.0, "", &vec![b'a'; MAX_CREDENTIAL_BYTES + 1])
        .expect_err("too large");
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    // The stored value is untouched by the refused write.
    let value = read_generic_credential(&target.0)
        .expect("read")
        .expect("present");
    assert_eq!(value.len(), MAX_CREDENTIAL_BYTES);
}

#[test]
fn bad_target_names_are_refused_before_windows_sees_them() {
    let long = "x".repeat(129);
    for bad in [
        "",
        "has space",
        "tab\there",
        "nul\0x",
        "caf\u{e9}",
        long.as_str(),
    ] {
        for result in [
            read_generic_credential(bad).map(|_| ()),
            write_generic_credential(bad, "", b"v"),
            delete_generic_credential(bad).map(|_| ()),
        ] {
            let error = result.expect_err("refused");
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput, "{bad:?}");
        }
    }
}
