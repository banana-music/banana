use crate::code_signature::{HeldFile, verified_signer};
use std::path::PathBuf;

fn system32(name: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    PathBuf::from(root).join("System32").join(name)
}

#[test]
fn a_file_without_a_signature_has_no_signer() {
    let dir = std::env::temp_dir().join(format!("banana-signature-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("unsigned.exe");
    std::fs::write(&file, b"MZ not a real program").unwrap();
    let held = HeldFile::open(&file).unwrap();
    assert!(verified_signer(&held).is_err());
    drop(held);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_held_file_cannot_be_changed_or_renamed_meanwhile() {
    let dir = std::env::temp_dir().join(format!("banana-signature-hold-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("held.exe");
    std::fs::write(&file, b"MZ").unwrap();
    let held = HeldFile::open(&file).unwrap();
    assert!(std::fs::write(&file, b"changed").is_err());
    assert!(std::fs::rename(&file, dir.join("moved.exe")).is_err());
    assert!(std::fs::read(&file).is_ok());
    drop(held);
    assert!(std::fs::write(&file, b"changed").is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The launcher keeps the file held while Windows starts it: holding must not stand in the way.
#[test]
fn a_held_program_can_still_be_started() {
    let cmd = system32("cmd.exe");
    let held = HeldFile::open(&cmd).unwrap();
    let job = crate::KillOnCloseJob::new().unwrap();
    let args = ["/d".into(), "/c".into(), "exit 7".into()];
    let env = [(
        "SystemRoot".into(),
        std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()),
    )];
    let mut started = crate::spawn_in_job(
        &job,
        &crate::SpawnRequest {
            exe: held.path(),
            args: &args,
            env: &env,
        },
    )
    .unwrap();
    assert_eq!(started.process.wait().unwrap(), 7);
}

/// Edge and its WebView2 runtime, which Banana needs anyway, carry Microsoft's signature in the file.
fn signed_in_the_file() -> Option<PathBuf> {
    let x86 =
        std::env::var_os("ProgramFiles(x86)").unwrap_or_else(|| r"C:\Program Files (x86)".into());
    let x86 = PathBuf::from(x86);
    let edge = x86.join(r"Microsoft\Edge\Application\msedge.exe");
    if edge.exists() {
        return Some(edge);
    }
    std::fs::read_dir(x86.join(r"Microsoft\EdgeWebView\Application"))
        .ok()?
        .flatten()
        .map(|entry| entry.path().join("msedgewebview2.exe"))
        .find(|path| path.exists())
}

#[test]
fn a_program_signed_in_the_file_names_its_signer() {
    let path = signed_in_the_file().expect("Edge or the WebView2 runtime is installed");
    let held = HeldFile::open(&path).unwrap();
    let signer = verified_signer(&held).unwrap();
    assert_eq!(signer.organization, "Microsoft Corporation");
    assert_eq!(signer.country, "US");
}

/// Spotify's own download, when `BANANA_TEST_SOLOIST_EXE` names one. The file is only read, never started.
#[test]
fn a_real_soloist_download_is_signed_by_spotify() {
    let Some(path) = std::env::var_os("BANANA_TEST_SOLOIST_EXE") else {
        return;
    };
    let held = HeldFile::open(std::path::Path::new(&path)).unwrap();
    let signer = verified_signer(&held).unwrap();
    assert_eq!(signer.organization, "Spotify AB");
    assert_eq!(signer.country, "SE");
}

/// Windows' own programs are signed only through system catalogs. Only a signature in the file counts here.
#[test]
fn a_program_signed_only_through_a_catalog_is_not_accepted() {
    let held = HeldFile::open(&system32("notepad.exe")).unwrap();
    assert!(verified_signer(&held).is_err());
}
