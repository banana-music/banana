//! An AppContainer process reads the folder it was granted and nothing else of the user's.

use std::ffi::OsString;
use std::io::Read;
use std::path::PathBuf;

use crate::sandbox::{Sandbox, delete_sandbox};
use crate::{KillOnCloseJob, SpawnRequest, spawn_in_job, spawn_sandboxed_in_job};

fn system_root() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot"))
}

fn run(sandbox: Option<&Sandbox>, command: &str) -> String {
    let job = KillOnCloseJob::new().expect("job");
    let exe = system_root().join("System32").join("cmd.exe");
    let args: Vec<OsString> = ["/d", "/c", command].iter().map(OsString::from).collect();
    // Windows points these at the container's own folders when it starts a sandboxed process, so they must be present.
    let mut env = vec![(OsString::from("SystemRoot"), system_root().into_os_string())];
    for name in ["LOCALAPPDATA", "TEMP", "TMP"] {
        env.push((OsString::from(name), std::env::var_os(name).expect(name)));
    }
    let request = SpawnRequest {
        exe: &exe,
        args: &args,
        env: &env,
    };
    let mut spawned = match sandbox {
        Some(sandbox) => spawn_sandboxed_in_job(&job, &request, sandbox),
        None => spawn_in_job(&job, &request),
    }
    .expect("spawn");
    drop(spawned.stdin);
    let mut out = String::new();
    spawned.stdout.read_to_string(&mut out).expect("stdout");
    spawned.process.wait().expect("wait");
    out
}

#[test]
fn a_sandboxed_process_reads_its_own_folder_and_not_the_users_files() {
    let name = format!("Banana.Test.Sandbox.{}", std::process::id());
    let root = std::env::temp_dir().join(format!("banana-sandbox-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let granted = root.join("granted");
    let other = root.join("other");
    std::fs::create_dir_all(&granted).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    // The file exists before the grant, so this also checks that the grant reaches what is already in the folder.
    std::fs::write(granted.join("mine.txt"), "granted-content").unwrap();
    std::fs::write(other.join("theirs.txt"), "private-content").unwrap();
    // No quotes inside: cmd.exe does not undo the backslash escapes the spawn uses for one argument.
    let command = format!(
        "type {} & type {}",
        granted.join("mine.txt").display(),
        other.join("theirs.txt").display()
    );

    // Without the sandbox the same command reads both.
    let plain = run(None, &command);
    assert!(
        plain.contains("granted-content") && plain.contains("private-content"),
        "{plain}"
    );

    let sandbox = Sandbox::open(&name, "Banana test sandbox").expect("sandbox");
    assert!(sandbox.data_dir().is_absolute());
    sandbox.grant_read(&granted).expect("grant");
    // Opening it again finds the same profile.
    let again = Sandbox::open(&name, "Banana test sandbox").expect("sandbox again");
    assert_eq!(again.data_dir(), sandbox.data_dir());
    let boxed = run(Some(&sandbox), &command);
    assert!(boxed.contains("granted-content"), "{boxed}");
    assert!(!boxed.contains("private-content"), "{boxed}");

    drop((sandbox, again));
    delete_sandbox(&name).expect("delete");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_sandboxed_process_has_no_console_not_even_a_hidden_one() {
    // CONOUT$ opens only in a process with a console.
    let probe = "(echo x>CONOUT$) && echo console || echo none";
    assert_eq!(run(None, probe).trim(), "console");
    let name = format!("Banana.Test.Console.{}", std::process::id());
    let sandbox = Sandbox::open(&name, "Banana test sandbox").expect("sandbox");
    assert_eq!(run(Some(&sandbox), probe).trim(), "none");
    drop(sandbox);
    delete_sandbox(&name).expect("delete");
}
